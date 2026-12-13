# Roadmap

## Current direction

A0–A4, A5.1, A5.2, A5.3 and A5.4 are accepted. Android TV and browser are the production clients: one shared React/TypeScript interface, Rust server and API, with platform adapters for playback, input and credentials. The browser is the desktop client. Retain GTK and Python as runnable references; Slint and the old native desktop milestone sequence are retired.

Use the approved mockup as the visual baseline. Develop common features once in the shared UI and test both clients. Browser automation is the primary rapid feedback loop; real Android TV tests remain necessary for remote input and Media3 playback.

## Accepted milestones

- A0/A1 — baseline, contracts and Android TV feasibility ([record](A0-A1-VERIFICATION.md)).
- A2 — Rust server foundation and protocol parity ([record](A2-VERIFICATION.md)).
- A3 — Android TV core workflows ([record](A3-VERIFICATION.md)).
- A4 — browser foundation and shared production UI ([record](A4-VERIFICATION.md)).
- A5.1 — YouTube subscriptions, device authorization, external playback and profile watched flags ([record](A5.1-VERIFICATION.md)).

- A5.2 — remaining core features, profile-specific YouTube, password login, catch-up and transfers ([record](A5.2-VERIFICATION.md)).
- A5.3 — Media Hub rebrand (`top.aalay.mediahub` / `media-hub-*`), refresh fixes, full Stalker configuration, UI/navigation alignment, and Playwright baseline ([record](A5.3-VERIFICATION.md)).

- A5.4 — authentication/settings polish, performance and player navigation ([record](A5.4-VERIFICATION.md)).

## Remaining milestones

| Phase | Scope |
| --- | --- |
| A5.2a | Global parental PIN and session-scoped adult channel access; persistent Watch Next opt-out and latest watched action; unified profile favorites with portal union. [Verification](A5.2a-VERIFICATION.md). |
| A5.5 | Containerization — native Cargo development/testing, shared `.env`, one Containerfile and compose.yaml for Docker and Podman including rootless, and persistent data; [verification](A5.5-VERIFICATION.md), [release APK and OAuth production](ANDROID-RELEASE.md). |
| A5.6 | Authenticated MCP server for agent-controlled Android TV playback — [implementation plan](A5.6-IMPLEMENTATION.md). |
| A5.7 | **In progress: performance, usability and playback hardening.** [Implementation and qualification plan](A5.7-HARDENING.md). Defer A5.6 and other feature development until this gate passes. Conditional desktop wrapper only if hardening demonstrates an unresolved need. |
| A5.8 | Local Library — server-local folders organized for Jellyfin, including multiple libraries and existing folder metadata/artwork; scan and play from both clients. No Jellyfin server dependency. |
| A6 | Release qualification: both clients, real media, recovery, security, performance and stability. |

See the [A5.3 verification record](A5.3-VERIFICATION.md) for progress and pending checks. See the [implementation plan](ANDROID-TV-FIRST-IMPLEMENTATION.md#11-milestones-and-acceptance-gates) for gates and [known issues](KNOWN-ISSUES.md) for the deferred backlog. Historical acceptance records do not imply that every release check has passed.
