//! Detects whether the git-ignored test fonts are present.
//!
//! `tests/integration.rs` `include_bytes!`s several OFL fonts that are not
//! committed (~17 MB). Without this gate a fresh clone fails to *compile* the
//! test target, which reads as a broken repository rather than a missing setup
//! step. Instead the suite is `#[cfg]`-ed out and the build warns.

use std::path::Path;

/// Fonts that `tests/integration.rs` embeds, relative to `tests/fonts/`.
const REQUIRED_FONTS: &[&str] = &[
    "JetBrainsMono-Regular.ttf",
    "SourceSans3-Regular.otf",
    "SourceCodePro-Regular.otf",
];

fn main() {
    println!("cargo::rustc-check-cfg=cfg(test_fonts)");
    println!("cargo::rerun-if-changed=tests/fonts");
    for name in REQUIRED_FONTS {
        // Watch each file too: replacing the directory can leave its mtime
        // older than the build, which the directory watch alone would miss.
        println!("cargo::rerun-if-changed=tests/fonts/{name}");
    }

    let missing: Vec<&str> = REQUIRED_FONTS
        .iter()
        .copied()
        .filter(|name| !Path::new("tests/fonts").join(name).exists())
        .collect();

    if missing.is_empty() {
        println!("cargo::rustc-cfg=test_fonts");
    } else {
        println!(
            "cargo::warning=integration tests skipped: {} missing from tests/fonts. \
             Run `bash scripts/download-test-fonts.sh` to enable them.",
            missing.join(", ")
        );
    }
}
