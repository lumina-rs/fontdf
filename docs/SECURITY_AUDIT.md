# Security Audit — TWiR Practices Review

**Date:** 2026-03-16
**Sources:** 23 issues of This Week in Rust (#620–#642, Oct 2025 – Mar 2026) and 6 linked security articles.
**Scope:** Supply chain, unsafe code hygiene, fuzzing, tooling, resource safety.
**Methodology:** Same framework as the Lumina compositor audit.

---

## How to Use This File

Work through items top-to-bottom (critical first). For each fix:
1. Read the referenced files and understand context
2. Implement the fix described
3. Mark the item `[x]` when done

---

## Current Strengths (No Action Needed)

These areas were audited and found to be in good shape:

| Area | Status | Notes |
|------|--------|-------|
| `#![deny(unsafe_code)]` | Enforced at `src/lib.rs:54` | Zero unsafe blocks in entire codebase |
| Raw pointers | None found | No `*const`, `*mut`, `transmute`, `from_raw`, `as_ptr` |
| Dependency pinning | All deps use pinned minor versions | `Cargo.lock` committed |
| No git/registry dependencies | Only crates.io deps | Clean supply chain |
| Error handling | Custom `Error` enum with `#[non_exhaustive]` | 12 variants covering all failure modes, `Result<T>` alias |
| Serialization safety | Standard serde derives, no custom deserializers | No injection vectors |
| Memory safety | Zero raw pointers, pure safe Rust | Excellent |
| Font parsing | Delegated to `ttf-parser`/`swash` with proper error wrapping | `Error::FontRead`, `Error::FontParse` |
| CLI argument validation | Format, packing, charset all validated | `src/cli.rs:63–136` |
| Config validation | `MsdfConfig::validate()` checks all numeric fields | `src/core/config.rs:146–176` |
| Safe integer ops | `saturating_sub`/`saturating_add` in metrics and packing | Good defensive arithmetic |

---

## Critical — Supply chain has no automated scanning

### S1. Add `cargo-deny` with `deny.toml`

- [x] **Fix:** Create `deny.toml` at project root with advisory, license, and duplicate crate checks.

fontdf has 10+ dependencies with zero automated vulnerability checking.

**What to do:**

1. Install: `cargo install cargo-deny`
2. Create `deny.toml`:

```toml
[advisories]
db-path = "~/.cargo/advisory-db"
db-urls = ["https://github.com/rustsec/advisory-db"]
vulnerability = "deny"
unmaintained = "warn"
yanked = "warn"
notice = "warn"

[licenses]
unlicensed = "deny"
allow = [
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "Unicode-3.0",
    "Unicode-DFS-2016",
]

[bans]
multiple-versions = "warn"
wildcards = "deny"

[sources]
unknown-registry = "deny"
unknown-git = "deny"
allow-registry = ["https://github.com/rust-lang/crates.io-index"]
allow-git = []
```

3. Run: `cargo deny check`

### S2. Install and run `cargo-audit`

- [x] **Fix:** `cargo install cargo-audit && cargo audit` (included in CI workflow)

---

## High — Missing CI and automation

### CI1. Create a basic CI workflow

- [x] **Fix:** Create `.github/workflows/ci.yml`

There is no `.github/` directory at all. A minimal security-relevant CI should include:

```yaml
name: CI
on: [push, pull_request]

jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - run: cargo check --all-features
      - run: cargo test --all-features
      - run: cargo clippy --all-features -- -D warnings

  security:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - run: cargo install cargo-deny
      - run: cargo deny check
      - run: cargo install cargo-audit
      - run: cargo audit
```

### CI2. Enable security-relevant Clippy lints

- [x] **Fix:** Add to `Cargo.toml`:

```toml
[lints.clippy]
unwrap_used = "warn"
expect_used = "warn"
cast_possible_truncation = "warn"
cast_sign_loss = "warn"
cast_possible_wrap = "warn"
```

---

## High — Panic sources in library code

### P1. Convert `assert_eq!` in `Bitmap::from_data` to `Result`

- [x] **Fix:** `src/core/bitmap.rs:45–51`

The `from_data` constructor uses `assert_eq!` to validate dimensions, which panics on invalid input. This is production library code — it should return `Result<Self>` instead.

```rust
// Current (panics):
assert_eq!(data.len(), (width as usize) * (height as usize) * channels);

// Should be:
if data.len() != (width as usize) * (height as usize) * channels {
    return Err(Error::InvalidConfig(
        "bitmap data length does not match width * height * channels".into()
    ));
}
```

### P2. Convert `.expect()` calls in bitmap image methods to `Result`

- [x] **Fix:** `src/core/bitmap.rs:200` and `src/core/bitmap.rs:210`

The `save_png` and `to_image` methods use `.expect("Failed to create image buffer")`. These should propagate errors via `?` instead.

```rust
// Current (panics):
ImageBuffer::from_raw(...).expect("Failed to create image buffer");

// Should be:
ImageBuffer::from_raw(...).ok_or_else(|| Error::Image("failed to create image buffer".into()))?;
```

### P3. Convert `.expect()` in contour winding to `Result` or document invariant

- [x] **Fix:** `src/math/contour.rs:407` (in test code — `.expect()` is appropriate; invariant is that `.winding()` on line 404 populates the cache)

```rust
let reversed_winding = c.cached_winding().expect("winding should be cached");
```

This assumes a precondition (winding was previously cached). Either return `Result` or add a `// SAFETY:` style invariant comment explaining why the cache is guaranteed to be populated at this point.

---

## Medium — Integer overflow in bitmap allocation

### O1. Add checked arithmetic for bitmap dimensions

- [x] **Fix:** `src/core/bitmap.rs:28` and `src/core/error_correction.rs:49`

```rust
// Current (can overflow on extreme inputs):
let size = (width as usize) * (height as usize) * channels;

// Should be:
let size = (width as usize)
    .checked_mul(height as usize)
    .and_then(|s| s.checked_mul(channels))
    .ok_or_else(|| Error::InvalidConfig("bitmap dimensions overflow".into()))?;
```

Similarly in `error_correction.rs:49`:
```rust
let size = (width * height) as usize;  // should use checked arithmetic
```

---

## Medium — Fuzzing and dynamic analysis

### F1. Add fuzz targets for font parsing

- [ ] **Fix:** Create `fuzz/` directory with `cargo-fuzz` targets.

fontdf parses complex external data (font files). Fuzzing the parsing paths would catch edge cases that unit tests miss.

```bash
cargo install cargo-fuzz
cargo fuzz init
```

Priority fuzz targets:

| Input | Entry point | Why fuzz |
|-------|-------------|----------|
| TTF/OTF bytes | `ttf_parser::Face::parse()` via bridge | Untrusted font data |
| MsdfConfig values | `MsdfConfig::validate()` + generation pipeline | Edge case numeric inputs |
| Glyph outlines | Contour flattening + SDF generation | Complex geometric math |

Example target:

```rust
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Exercise the full pipeline with arbitrary font bytes
    if let Ok(face) = ttf_parser::Face::parse(data, 0) {
        let config = fontdf::MsdfConfig::default();
        let _ = fontdf::generate_msdf(&face, 'A', &config);
    }
});
```

### F2. Add Miri to CI for undefined behavior detection

- [x] **Fix:** Add a Miri job to CI.

fontdf is 100% safe Rust, so Miri should pass cleanly. Running it confirms no UB from dependencies via safe APIs.

```yaml
  miri:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@nightly
        with:
          components: miri
      - run: cargo miri test --all-features
```

### F3. Add property-based testing for math module

- [x] **Fix:** Add `proptest` as a dev-dependency and write property tests for `src/math/`.

The math module contains intersection, distance field, and contour algorithms that would benefit from property-based testing:

```rust
#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn sdf_distance_never_nan(
            px in -100.0f32..100.0,
            py in -100.0f32..100.0,
        ) {
            // Generate a simple shape and verify SDF never returns NaN
            let distance = compute_sdf(px, py, &test_contour());
            prop_assert!(!distance.is_nan());
        }

        #[test]
        fn partial_cmp_never_panics(
            a in prop::num::f32::ANY,
            b in prop::num::f32::ANY,
        ) {
            // Verify our sort comparisons handle NaN gracefully
            let _ = a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal);
        }
    }
}
```

---

## Low — Defensive improvements

### L1. Replace `.unwrap()` on `partial_cmp` with fallback ordering

- [x] **Fix:** `src/math/intersection.rs:288` and `src/core/planarizer.rs:231` (line 735 is in test code — `.unwrap()` is appropriate there)

These use `.unwrap()` on `partial_cmp` which panics if either value is NaN. Replace with a total ordering fallback:

```rust
// Current:
intersections.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());

// Better:
intersections.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
```

Note: `error_correction.rs:133` already does this correctly — follow that pattern.

### L2. Add SBOM generation to release process

- [ ] **Fix:** Add `cargo install cargo-sbom && cargo sbom > sbom.json` to the release workflow.

An SBOM lets downstream consumers (like Lumina) audit fontdf's dependency tree.

---

## Verification

After completing S1 and S2:

```bash
cargo deny check       # Advisory + license + ban checks
cargo audit            # RustSec CVE database check
cargo clippy --all-features -- -D warnings  # Lint check
```

After completing F1:

```bash
cargo fuzz run font_parser -- -max_total_time=300  # 5-minute fuzz run
```
