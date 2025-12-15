#!/bin/bash
# Download test fonts for fontdf examples and tests
#
# Usage: ./scripts/download-test-fonts.sh

set -e

FONTS_DIR="tests/fonts"
mkdir -p "$FONTS_DIR"

echo "Downloading test fonts..."

# JetBrains Mono - good test case with curves and sharp corners
if [ ! -f "$FONTS_DIR/JetBrainsMono-Regular.ttf" ]; then
    echo "  Downloading JetBrains Mono..."
    curl -sL -o "$FONTS_DIR/JetBrainsMono-Regular.ttf" \
        "https://github.com/JetBrains/JetBrainsMono/raw/master/fonts/ttf/JetBrainsMono-Regular.ttf"
fi

# Inter - popular UI font
if [ ! -f "$FONTS_DIR/Inter-Regular.ttf" ]; then
    echo "  Downloading Inter..."
    curl -sL -o "$FONTS_DIR/Inter-Regular.ttf" \
        "https://github.com/rsms/inter/raw/master/docs/font-files/Inter-Regular.ttf"
fi

echo "Done! Fonts downloaded to $FONTS_DIR/"
ls -la "$FONTS_DIR"/*.ttf 2>/dev/null || echo "No fonts found"
