# Roadmap

## Current direction

A0–A4, A5.1, A5.2, A5.3, A5.4, A5.6 and A5.7 are accepted. A5.8 Local Library is deferred indefinitely. A6 is the next release qualification phase. Android TV and browser are the production clients: one shared React/TypeScript interface, Rust server and API, with platform adapters for playback, input and credentials. The browser is the desktop client. Retain GTK and Python as runnable references; Slint and the old native desktop milestone sequence are retired.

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

- A5.6 — authenticated MCP server for agent-controlled Android TV playback; **accepted December 16, 2026** ([implementation](A5.6-IMPLEMENTATION.md), [verification](A5.6-VERIFICATION.md)).
- A5.7 — performance, usability and playback hardening; **accepted December 15, 2026**, completion reaffirmed December 16 ([record](A5.7-HARDENING.md), [catalog performance plan](PERFORMANCE-IMPROVEMENT-PLAN.md)).

## Remaining milestones

| Phase | Scope |
| --- | --- |
| A5.2a | Global parental PIN and session-scoped adult channel access; persistent Watch Next opt-out and latest watched action; unified profile favorites with portal union. [Verification](A5.2a-VERIFICATION.md). |
| A5.5 | Containerization — native Cargo development/testing, shared `.env`, one Containerfile and compose.yaml for Docker and Podman including rootless, and persistent data; [verification](A5.5-VERIFICATION.md), [release APK and OAuth production](ANDROID-RELEASE.md). |
| A6 | Release qualification: both clients, real media, recovery, security, performance and stability. Carry forward outstanding qualification checks from completed milestones, including A5.6 and A5.7. |

## Deferred indefinitely

- A5.8 — Local Library: server-local Jellyfin-organized folders, multiple libraries and existing metadata/artwork. Retained as a possible future feature, not a release requirement or dependency for A6. Existing downloads and recordings remain supported.

See the [A5.3 verification record](A5.3-VERIFICATION.md) for progress and pending checks. See the [implementation plan](ANDROID-TV-FIRST-IMPLEMENTATION.md#11-milestones-and-acceptance-gates) for gates and [known issues](KNOWN-ISSUES.md) for the deferred backlog. Historical acceptance records do not imply that every release check has passed.
