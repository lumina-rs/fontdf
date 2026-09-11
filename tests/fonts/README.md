# Test Fonts

This directory contains fonts used for testing and examples. Font files are not committed to the repository to keep download size small.

## Download test fonts

Run the download script:

```bash
./scripts/download-test-fonts.sh
```

## Included fonts

### TTF (TrueType outlines - quadratic Bézier curves)
- **JetBrains Mono** - Monospace font with sharp corners, good test case
- **Inter** - Popular UI font, as the variable font `InterVariable.ttf` (upstream no longer ships static instances here)

### OTF with CFF outlines (PostScript/cubic Bézier curves)
These are important for macOS system font compatibility:
- **Source Code Pro** - Adobe's monospace font
- **Source Sans 3** - Adobe's sans-serif font
- **Source Serif 4** - Adobe's serif font

## Manual download

TTF fonts:
- https://github.com/JetBrains/JetBrainsMono/raw/master/fonts/ttf/JetBrainsMono-Regular.ttf
- https://github.com/rsms/inter/raw/master/docs/font-files/InterVariable.ttf

OTF/CFF fonts:
- https://github.com/adobe-fonts/source-code-pro/raw/release/OTF/SourceCodePro-Regular.otf
- https://github.com/adobe-fonts/source-sans/raw/release/OTF/SourceSans3-Regular.otf
- https://github.com/adobe-fonts/source-serif/raw/release/OTF/SourceSerif4-Regular.otf

## Bring your own fonts

You can also copy any TTF or OTF font to this directory for testing.
`test_bulk_kerning_matches_pairwise` reads this directory at runtime, so an extra
font is checked without touching the test.

That is worth doing for a font with a **`kern` table**: every font fetched above
keeps its kerning in GPOS instead, so the `kern` path of the bulk extraction has
no coverage here. DejaVu Sans is the usual example (it ships with most Linux
distributions, at `/usr/share/fonts/TTF/DejaVuSans.ttf`).
