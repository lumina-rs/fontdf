//! CLI utilities for the fontdf command-line tool.
//!
//! This module provides argument parsing and utilities for the fontdf CLI.
//! The actual CLI binary is in `src/bin/fontdf.rs`.

use std::path::PathBuf;

use clap::Parser;

use crate::atlas::Charset;
use crate::core::DistanceFieldFormat;
use crate::error::{Error, Result};
use crate::packing::Packing;

/// Command-line arguments for the fontdf tool.
#[derive(Parser, Debug)]
#[command(name = "fontdf")]
#[command(version, about = "Generate SDF/MSDF font atlases", long_about = None)]
pub struct Args {
    /// Input font file (.ttf or .otf)
    #[arg(short, long)]
    pub font: PathBuf,

    /// Output file base name (without extension).
    /// Creates {output}.json and {output}_0.png, {output}_1.png, etc.
    #[arg(short, long)]
    pub output: PathBuf,

    /// Output format: sdf, msdf, or mtsdf
    #[arg(long, default_value = "msdf")]
    pub format: String,

    /// Pixels per em (glyph rendering size)
    #[arg(long, default_value = "48.0")]
    pub em_size: f32,

    /// Distance field range in pixels
    #[arg(long, default_value = "4.0")]
    pub range: f32,

    /// Packing algorithm: skyline or maxrects
    #[arg(long, default_value = "skyline")]
    pub packing: String,

    /// Maximum atlas dimension (width and height)
    #[arg(long, default_value = "2048")]
    pub max_size: u32,

    /// Padding between glyphs in pixels
    #[arg(long, default_value = "1")]
    pub padding: u32,

    /// Character set to include.
    /// Options: ascii, latin1, all-glyphs, custom string, file:path.txt,
    /// unicode-range:XXXX-YYYY, or glyphs:N,M-P
    #[arg(long, default_value = "ascii")]
    pub charset: String,

    /// Include kerning pairs in output. `--kerning false` disables extraction.
    #[arg(
        long,
        default_value_t = true,
        action = clap::ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
    )]
    pub kerning: bool,

    /// Worker threads for glyph generation. Defaults to one per available core.
    ///
    /// Only exists when built with the `rayon` feature; a `cli-base` build is
    /// single-threaded and rejects the flag rather than ignoring it.
    #[cfg(feature = "rayon")]
    #[arg(short = 'j', long)]
    pub threads: Option<usize>,
}

impl Args {
    /// Parse command-line arguments.
    pub fn parse_args() -> Self {
        Self::parse()
    }

    /// Size the rayon pool that glyph generation will run on.
    ///
    /// Call once, before any parallel work: `build_global` installs the process
    /// pool and refuses a second install. Without `-j` nothing is installed and
    /// rayon sizes itself from the available parallelism, which already accounts
    /// for CPU affinity and cgroup quota -- so the flag is for asking for *fewer*
    /// threads than the machine has, on a shared or throttled box.
    #[cfg(feature = "rayon")]
    pub fn configure_thread_pool(&self) -> Result<()> {
        let Some(threads) = self.threads else {
            return Ok(());
        };

        // rayon reads 0 as "pick for me", which is not what someone typing it
        // means -- they either miscomputed a shell expression or expected no
        // parallelism at all. Neither should be answered with every core.
        if threads == 0 {
            return Err(Error::invalid_config(
                "threads",
                "--threads must be at least 1",
            ));
        }

        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build_global()
            .map_err(|e| Error::invalid_config("threads", e.to_string()))
    }

    /// Without rayon there is no pool to size, and `-j` does not parse.
    #[cfg(not(feature = "rayon"))]
    pub fn configure_thread_pool(&self) -> Result<()> {
        Ok(())
    }

    /// Parse the charset string into a Charset enum.
    pub fn parse_charset(&self) -> Result<Charset> {
        let s = self.charset.as_str();

        if s == "ascii" {
            return Ok(Charset::Ascii);
        }

        if s == "latin1" {
            return Ok(Charset::Latin1);
        }

        // Every glyph in the font, including those only shaping can select.
        if s == "all-glyphs" {
            return Ok(Charset::AllGlyphs);
        }

        // Glyph ids: glyphs:4,7,100-120. Decimal, because that is what a shaper
        // and a font inspector both report; the unicode-range form above is the
        // one that takes hex.
        if let Some(ids_str) = s.strip_prefix("glyphs:") {
            let mut ids = Vec::new();
            for part in ids_str.split(',') {
                let part = part.trim();
                let parse = |value: &str| -> Result<u16> {
                    value.parse::<u16>().map_err(|_| {
                        Error::invalid_argument(format!("Invalid glyph id '{}'", value))
                    })
                };

                match part.split_once('-') {
                    Some((low, high)) => {
                        let (start, end) = (parse(low)?, parse(high)?);
                        if start > end {
                            return Err(Error::invalid_argument(format!(
                                "Glyph range '{}' runs backwards",
                                part
                            )));
                        }
                        ids.extend(start..=end);
                    }
                    None => ids.push(parse(part)?),
                }
            }
            return Ok(Charset::Glyphs(ids));
        }

        // File reference: file:path/to/chars.txt
        if let Some(path) = s.strip_prefix("file:") {
            let contents = std::fs::read_to_string(path).map_err(|e| {
                Error::invalid_argument(format!("Failed to read charset file '{}': {}", path, e))
            })?;
            let chars: Vec<char> = contents
                .chars()
                .filter(|c| !c.is_whitespace() || *c == ' ')
                .collect();
            return Ok(Charset::Custom(chars));
        }

        // Unicode range: unicode-range:XXXX-YYYY or unicode-range:XXXX-YYYY,ZZZZ-WWWW
        if let Some(ranges_str) = s.strip_prefix("unicode-range:") {
            let mut ranges = Vec::new();
            for range_str in ranges_str.split(',') {
                let range_str = range_str.trim();
                let parts: Vec<&str> = range_str.split('-').collect();
                let [low, high] = parts.as_slice() else {
                    return Err(Error::invalid_argument(format!(
                        "Invalid unicode range '{}', expected format XXXX-YYYY",
                        range_str
                    )));
                };
                let start = u32::from_str_radix(low, 16)
                    .map_err(|_| Error::invalid_argument(format!("Invalid hex value '{}'", low)))?;
                let end = u32::from_str_radix(high, 16).map_err(|_| {
                    Error::invalid_argument(format!("Invalid hex value '{}'", high))
                })?;
                let start_char = char::from_u32(start).ok_or_else(|| {
                    Error::invalid_argument(format!("Invalid codepoint {:X}", start))
                })?;
                let end_char = char::from_u32(end).ok_or_else(|| {
                    Error::invalid_argument(format!("Invalid codepoint {:X}", end))
                })?;
                if start_char > end_char {
                    return Err(Error::invalid_argument(format!(
                        "Unicode range '{}' runs backwards",
                        range_str
                    )));
                }
                ranges.push(start_char..=end_char);
            }
            return Ok(Charset::Ranges(ranges));
        }

        // Otherwise, treat as custom character string
        Ok(Charset::Custom(s.chars().collect()))
    }

    /// Parse the packing algorithm string.
    pub fn parse_packing(&self) -> Result<Packing> {
        match self.packing.to_lowercase().as_str() {
            "skyline" => Ok(Packing::Skyline),
            "maxrects" => Ok(Packing::MaxRects),
            _ => Err(Error::invalid_format(&self.packing, "skyline or maxrects")),
        }
    }

    /// Parse the format string into a DistanceFieldFormat.
    pub fn distance_field_format(&self) -> Result<DistanceFieldFormat> {
        match self.format.to_lowercase().as_str() {
            "sdf" => Ok(DistanceFieldFormat::Sdf),
            "msdf" => Ok(DistanceFieldFormat::Msdf),
            "mtsdf" => Ok(DistanceFieldFormat::Mtsdf),
            _ => Err(Error::invalid_format(&self.format, "sdf, msdf, or mtsdf")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn args(extra: &[&str]) -> Args {
        let mut argv = vec!["fontdf", "--font", "f.ttf", "--output", "out"];
        argv.extend_from_slice(extra);
        Args::try_parse_from(argv).expect("args should parse")
    }

    #[test]
    fn kerning_defaults_on() {
        assert!(args(&[]).kerning);
    }

    #[test]
    fn kerning_accepts_a_bare_flag() {
        assert!(args(&["--kerning"]).kerning);
    }

    /// Regression: `--kerning` was a plain `bool` flag with `default_value =
    /// "true"`, so it was always on and `--kerning false` was rejected as an
    /// unexpected argument -- there was no way to turn extraction off.
    #[test]
    fn kerning_can_be_disabled() {
        assert!(!args(&["--kerning", "false"]).kerning);
        assert!(args(&["--kerning", "true"]).kerning);
    }

    /// `-j` is a request for *fewer* threads than the machine has, so absent
    /// means "rayon decides" -- not some fixed number this code picked.
    #[cfg(feature = "rayon")]
    #[test]
    fn threads_default_to_the_pool_default() {
        assert_eq!(args(&[]).threads, None);
        assert_eq!(args(&["-j", "4"]).threads, Some(4));
        assert_eq!(args(&["--threads", "4"]).threads, Some(4));
    }

    /// `-j 0` reaches rayon as "use the default", i.e. every core -- the
    /// opposite of what the number asks for. It has to be refused before it
    /// gets there, and refused without installing a pool.
    #[cfg(feature = "rayon")]
    #[test]
    fn threads_rejects_zero() {
        let err = args(&["-j", "0"])
            .configure_thread_pool()
            .expect_err("zero threads should be refused");
        assert!(err.to_string().contains("at least 1"), "{}", err);
    }

    fn charset(spec: &str) -> Charset {
        args(&["--charset", spec])
            .parse_charset()
            .expect("charset should parse")
    }

    #[test]
    fn charset_parses_glyph_ids() {
        let Charset::Glyphs(ids) = charset("glyphs:4,7,100-103") else {
            panic!("expected a glyph-id charset");
        };
        assert_eq!(ids, vec![4, 7, 100, 101, 102, 103]);

        assert!(matches!(charset("all-glyphs"), Charset::AllGlyphs));
    }

    /// A single-id range and the largest id both have to survive: `65535-65535`
    /// is a legal request, and `start..=end` on `u16` is where an inclusive
    /// range at the type's ceiling would go wrong if it were written `start..end`.
    #[test]
    fn charset_glyph_range_edges() {
        let Charset::Glyphs(ids) = charset("glyphs:9-9,65534-65535") else {
            panic!("expected a glyph-id charset");
        };
        assert_eq!(ids, vec![9, 65534, 65535]);
    }

    #[test]
    fn charset_rejects_malformed_glyph_ids() {
        let bad = |spec: &str| {
            args(&["--charset", spec])
                .parse_charset()
                .expect_err("should be rejected")
        };

        bad("glyphs:abc");
        bad("glyphs:70000"); // past u16
        bad("glyphs:10-4"); // backwards
        bad("glyphs:"); // empty
    }

    /// The character forms must keep working: `glyphs:` and `all-glyphs` are new
    /// spellings, not a change to what an ordinary string means.
    #[test]
    fn charset_character_forms_unchanged() {
        assert!(matches!(charset("ascii"), Charset::Ascii));
        assert!(matches!(charset("latin1"), Charset::Latin1));
        let Charset::Custom(chars) = charset("glyph") else {
            panic!("a bare word is still a custom character list");
        };
        assert_eq!(chars, vec!['g', 'l', 'y', 'p', 'h']);
    }
}
