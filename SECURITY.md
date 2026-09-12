# Security Policy

## Reporting a Vulnerability

Report privately through [GitHub Security Advisories](https://github.com/lumina-rs/fontdf/security/advisories/new) — the **Report a vulnerability** button on the Security tab. Please don't open a public issue for a security problem.

Include what you'd want if you were fixing it: what happens, the smallest input or sequence that triggers it, and what you think the impact is. A proof of concept helps and is never required.

This is a small project, so expect a person rather than a process: an acknowledgement within a few days, and an honest answer about severity and timing rather than a promised SLA. If a report turns out to be a plain bug, it moves to the public tracker with credit.

## What Counts

This crate parses untrusted binary font data — a font is attacker-controlled input in any application that loads one from a document, a download, or a user's system. Treat as a vulnerability:

- **Anything reachable from a malformed or hostile face**: a panic, an out-of-bounds read, an unbounded allocation, or a loop that doesn't terminate.
- **Resource exhaustion from plausible input** — a glyph, charset or atlas configuration that drives memory or time far beyond what its size suggests.
- **Anything in the CLI that escapes its inputs and outputs**, such as a path written outside the directory you asked for.

There is no `unsafe` in this crate, so memory-safety defects would have to come from a dependency — those still count, and still get reported here first.

Reports that don't count: slow generation of a genuinely large atlas, and a panic from an API contract your own code violated.

## Supported Versions

Pre-1.0 and unreleased. Fixes land on `main`; there are no maintained release branches to backport to.

## Dependency Auditing

The supply chain is checked in CI and you can run the same locally:

```bash
cargo deny check    # advisories, licenses, bans, sources
cargo audit         # RustSec CVE database
```
