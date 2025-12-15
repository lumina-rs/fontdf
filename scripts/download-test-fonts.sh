#!/bin/bash
# Download test fonts for fontdf examples and tests
#
# Usage: ./scripts/download-test-fonts.sh

set -e

FONTS_DIR="tests/fonts"
mkdir -p "$FONTS_DIR"

echo "Downloading test fonts..."

# =============================================================================
# TTF fonts (TrueType outlines - quadratic Bézier curves)
# =============================================================================

# JetBrains Mono - good test case with curves and sharp corners
if [ ! -f "$FONTS_DIR/JetBrainsMono-Regular.ttf" ]; then
    echo "  Downloading JetBrains Mono (TTF)..."
    curl -sL -o "$FONTS_DIR/JetBrainsMono-Regular.ttf" \
        "https://github.com/JetBrains/JetBrainsMono/raw/master/fonts/ttf/JetBrainsMono-Regular.ttf"
fi

# Inter - popular UI font
if [ ! -f "$FONTS_DIR/Inter-Regular.ttf" ]; then
    echo "  Downloading Inter (TTF)..."
    curl -sL -o "$FONTS_DIR/Inter-Regular.ttf" \
        "https://github.com/rsms/inter/raw/master/docs/font-files/Inter-Regular.ttf"
fi

# =============================================================================
# OTF fonts with CFF outlines (PostScript/cubic Bézier curves)
# These are important for macOS system font compatibility
# =============================================================================

# Source Code Pro - Adobe's open source monospace font (CFF outlines)
if [ ! -f "$FONTS_DIR/SourceCodePro-Regular.otf" ]; then
    echo "  Downloading Source Code Pro (OTF/CFF)..."
    curl -sL -o "$FONTS_DIR/SourceCodePro-Regular.otf" \
        "https://github.com/adobe-fonts/source-code-pro/raw/release/OTF/SourceCodePro-Regular.otf"
fi

# Source Sans 3 - Adobe's open source sans-serif font (CFF outlines)
if [ ! -f "$FONTS_DIR/SourceSans3-Regular.otf" ]; then
    echo "  Downloading Source Sans 3 (OTF/CFF)..."
    curl -sL -o "$FONTS_DIR/SourceSans3-Regular.otf" \
        "https://github.com/adobe-fonts/source-sans/raw/release/OTF/SourceSans3-Regular.otf"
fi

# Source Serif 4 - Adobe's open source serif font (CFF outlines)
if [ ! -f "$FONTS_DIR/SourceSerif4-Regular.otf" ]; then
    echo "  Downloading Source Serif 4 (OTF/CFF)..."
    curl -sL -o "$FONTS_DIR/SourceSerif4-Regular.otf" \
        "https://github.com/adobe-fonts/source-serif/raw/release/OTF/SourceSerif4-Regular.otf"
fi

# =============================================================================
# CJK fonts (Chinese, Japanese, Korean support)
# =============================================================================

# Noto Sans JP - Google's open source CJK font (OTF with CFF outlines)
# Supports Japanese, Chinese, and Korean characters
if [ ! -f "$FONTS_DIR/NotoSansJP-Regular.otf" ]; then
    echo "  Downloading Noto Sans JP (OTF/CFF, CJK support)..."
    curl -sL -o "$FONTS_DIR/NotoSansJP-Regular.otf" \
        "https://github.com/notofonts/noto-cjk/raw/main/Sans/OTF/Japanese/NotoSansCJKjp-Regular.otf"
fi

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
