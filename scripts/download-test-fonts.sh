#!/bin/bash
# Download test fonts for fontdf examples and tests
#
# Usage: ./scripts/download-test-fonts.sh

set -e

FONTS_DIR="tests/fonts"
mkdir -p "$FONTS_DIR"

# Fetch one font, or leave nothing behind.
#
# `curl -sL -o file` happily writes a 404 page to the target, which then sits in
# tests/fonts looking like a font until something tries to parse it and reports
# "unknown magic". So: -f to fail on an HTTP error, a temporary file so a partial
# transfer never lands under the real name, and a check that what arrived starts
# with a known sfnt version tag.
fetch_font() {
    local name=$1 url=$2 description=$3

    if [ -f "$FONTS_DIR/$name" ]; then
        return 0
    fi

    echo "  Downloading $description..."
    local tmp="$FONTS_DIR/.$name.part"
    if ! curl -fsSL -o "$tmp" "$url"; then
        rm -f "$tmp"
        echo "    FAILED: $url is unreachable or gone. Skipping $name." >&2
        return 0
    fi

    # 00010000 = TrueType outlines, OTTO = CFF outlines, true/ttcf = the rarer tags.
    local magic
    magic=$(head -c 4 "$tmp" | od -An -tx1 | tr -d ' \n')
    case "$magic" in
        00010000|4f54544f|74727565|74746366) mv "$tmp" "$FONTS_DIR/$name" ;;
        *)
            rm -f "$tmp"
            echo "    FAILED: $url did not return a font (magic $magic). Skipping $name." >&2
            ;;
    esac
}

echo "Downloading test fonts..."

# =============================================================================
# TTF fonts (TrueType outlines - quadratic Bézier curves)
# =============================================================================

# JetBrains Mono - good test case with curves and sharp corners
fetch_font "JetBrainsMono-Regular.ttf" \
    "https://github.com/JetBrains/JetBrainsMono/raw/master/fonts/ttf/JetBrainsMono-Regular.ttf" \
    "JetBrains Mono (TTF)"

# Inter - popular UI font. Upstream removed the static instances from
# docs/font-files, so this is the variable font; ttf-parser reads its default
# instance. Nothing in the test suite requires it.
fetch_font "InterVariable.ttf" \
    "https://github.com/rsms/inter/raw/master/docs/font-files/InterVariable.ttf" \
    "Inter (variable TTF)"

# =============================================================================
# OTF fonts with CFF outlines (PostScript/cubic Bézier curves)
# These are important for macOS system font compatibility
# =============================================================================

# Source Code Pro - Adobe's open source monospace font (CFF outlines)
fetch_font "SourceCodePro-Regular.otf" \
    "https://github.com/adobe-fonts/source-code-pro/raw/release/OTF/SourceCodePro-Regular.otf" \
    "Source Code Pro (OTF/CFF)"

# Source Sans 3 - Adobe's open source sans-serif font (CFF outlines)
fetch_font "SourceSans3-Regular.otf" \
    "https://github.com/adobe-fonts/source-sans/raw/release/OTF/SourceSans3-Regular.otf" \
    "Source Sans 3 (OTF/CFF)"

# Source Serif 4 - Adobe's open source serif font (CFF outlines)
fetch_font "SourceSerif4-Regular.otf" \
    "https://github.com/adobe-fonts/source-serif/raw/release/OTF/SourceSerif4-Regular.otf" \
    "Source Serif 4 (OTF/CFF)"

# =============================================================================
# CJK fonts (Chinese, Japanese, Korean support)
# =============================================================================

# Noto Sans JP - Google's open source CJK font (OTF with CFF outlines)
# Supports Japanese, Chinese, and Korean characters
fetch_font "NotoSansJP-Regular.otf" \
    "https://github.com/notofonts/noto-cjk/raw/main/Sans/OTF/Japanese/NotoSansCJKjp-Regular.otf" \
    "Noto Sans JP (OTF/CFF, CJK support)"

echo ""
echo "Done! Fonts downloaded to $FONTS_DIR/"
echo ""
echo "TTF fonts (TrueType outlines):"
ls -la "$FONTS_DIR"/*.ttf 2>/dev/null || echo "  None"
echo ""
echo "OTF fonts (CFF outlines):"
ls -la "$FONTS_DIR"/*.otf 2>/dev/null || echo "  None"
echo ""
echo "CJK fonts:"
ls -la "$FONTS_DIR"/NotoSans*.otf 2>/dev/null || echo "  None"
