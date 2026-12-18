# Contributing to fontdf

We welcome contributions from humans, AI agents, and organizations alike. fontdf turns a
TrueType or OpenType face into SDF, MSDF or MTSDF bitmaps and packs them into an atlas.
It is a generator, not a renderer and not a text shaper: it emits distance fields,
metrics and kerning, and leaves layout and drawing to whoever consumes them.

## Reporting Bugs and Requesting Features

You don't need a patch to contribute. Wrong glyphs, packing failures, metric mismatches
and ideas all belong in the [issue tracker](https://github.com/lumina-rs/fontdf/issues).
(Security vulnerabilities are the one exception — see
[Reporting Vulnerabilities](#reporting-vulnerabilities).)

A distance-field bug is only actionable if we can regenerate it, so include:

- **The font**, by name and version, and ideally a link. Bugs here are usually
  font-specific — a contour winding, a quadratic that doubles back, a glyph that maps
  from several codepoints.
- **The exact configuration** — format (SDF/MSDF/MTSDF), size, range, and the charset or
  codepoints involved.
- **What you expected and what you got.** A PNG of the atlas, or the JSON metadata, beats
  a description. For a rendering artefact, say how you sampled the field.
- **Whether it reproduces with `-j 1`.** The CLI fans glyphs across cores by default and
  output is meant to be byte-identical either way; if serial generation fixes it, that is
  a different and more serious bug — say so.

## Invariants

These are load-bearing, and each one was a bug once. A change that breaks any of them
will pass the test suite and produce wrong or non-reproducible output.

- **Output is deterministic across processes.** Edge colouring picks which edge to
  recolour by walking contours at an intersection, so the map it walks is a `BTreeMap`,
  not a `HashMap` — with a `HashMap` the same font produced different atlases on
  different runs. Nothing on a path that affects output may iterate an unordered
  collection.
- **Distance pruning is exact only because of the tie margin.** `cannot_improve` in
  `core/generator.rs` leaves a margin matching `SignedDistance::compare_with_tolerance`,
  which treats distances within 1e-6 as tied and breaks the tie on the pseudo-distance.
  A candidate merely *larger* than the current best can still displace it, so pruning
  with a bare `>` moves the output. The margin is relative as well as absolute, because
  a shape may arrive in em units or in font units.
- **Kerning precedence lives in `kerning`, and bulk extraction must re-decide pairwise.**
  Bulk extraction enumerates pairs that some subtable gives a non-zero value, then calls
  the per-pair `kerning` on each. Trusting the enumerated value instead is wrong: an
  earlier subtable answering *zero* suppresses a later subtable's non-zero value, and
  fonts really do carry many pair subtables (Source Sans 3 has 16).
- **Kerning lives in GPOS, not `kern`.** Of the test fonts only DejaVu has a `kern` table
  at all — `FontFace::kerning_pairs` reads that table alone and returns nothing for
  Source Sans 3, Source Serif 4, Inter, JetBrains Mono or Noto Sans JP. Reach for
  `kerning_pairs_for`.
- **Glyph id is the atlas key, so `Charset::resolve` deduplicates.** One entry per glyph,
  never per character; the entry carries a `codepoints` *list* because fonts map several
  codepoints onto one glyph (U+0020/U+00A0, U+002D/U+00AD), and a single codepoint field
  drops half of each pair from character lookup.

## Changes Meant to Preserve Output

Most work on the generator — a faster inner loop, a refactor, a lint cleanup — is meant
to leave every pixel where it was. The test suite does not check that: it asserts
properties of a bitmap, not equality with what the previous commit produced.
`scripts/ab-compare.sh` does.

```bash
scripts/ab-compare.sh                     # working tree vs HEAD
scripts/ab-compare.sh --baseline main     # ...vs another revision
scripts/ab-compare.sh --cjk               # include the slow CJK pages
```

It builds the baseline in a throwaway worktree, runs both binaries over the same fonts
and compares the atlases byte for byte, exiting non-zero and naming the configuration
that moved. Run it for any change that claims to preserve output, and say so in the PR.

If your change is a performance claim, measure the ceiling before rewriting anything
around it — stub the function you suspect to a constant and see what that actually buys.
An audit of this repo once called a change "roughly a 2× win" on an argument about loop
counts; it was 8–10%, because the two passes cost wildly different amounts per edge.

## Code Standards

- **No unsafe code.** Nothing here needs it.
- **No panics in library paths.** A malformed font is input, not a bug in the caller —
  return an error. Panics belong in tests and in the CLI's own startup.
- **No C dependencies.** Pure Rust is the reason this crate exists; a dependency that
  needs a build toolchain defeats the point.
- **Document public items.** The library is consumed by people who will only see the
  rustdoc.
- **Comments explain why, not what.** The invariants above are exactly the kind of thing
  worth a comment; narration of the next line is not.

## Before You Open a PR

Test fonts are not in the repository — fetch them first:

```bash
bash scripts/download-test-fonts.sh
```

Then run what your change touches:

```bash
cargo test --all-features
cargo clippy --all-features --all-targets -- -D warnings
cargo fmt --check
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --no-default-features
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features
```

CI also runs the feature matrix from both ends, and a new feature or a new `cfg` gate is
where this crate breaks:

```bash
cargo hack check --each-feature --no-dev-deps --exclude-all-features
cargo hack check --each-feature --examples --exclude-all-features
```

Examples need their own pass because `cargo check` never builds them and `--no-dev-deps`
strips them — an example that stops compiling is invisible otherwise. Examples declare
`required-features` rather than wrapping their body in a `#[cfg]`, which would only
produce dead-code warnings about correct code.

Changes touching the generator's arithmetic should also survive
`cargo miri test --lib --no-default-features --features atlas,skrifa,swash,image,serde,json`,
which CI runs (omitting `rayon`, whose `crossbeam-epoch` dependency trips Miri's
Stacked Borrows and leak checks).

You don't need to edit `CHANGELOG.md` in your PR (concurrent PRs conflict on it);
summarize any user-visible change in your PR description and a maintainer will update
`## [Unreleased]` on merge.

## Reporting Vulnerabilities

If you find a security issue, please report it privately via GitHub Security Advisories
on the repository. Do not open a public issue for security vulnerabilities. This crate
parses untrusted binary font data, so anything reachable from a malformed face counts.

## AI-assisted contributions

Using AI to write a patch is welcome here, and needs no apology or disclaimer in
the pull request — it is how most of this codebase was written. What does not
change: you own what you submit, you can explain why it works, and it meets the
same bar as everything else in this repo. A patch nobody can explain is the
problem, whatever wrote it.

## License

By contributing, you agree that your contributions will be dual-licensed under MIT and Apache 2.0, at the user's option.
