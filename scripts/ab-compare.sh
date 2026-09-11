#!/usr/bin/env bash
# Compare two builds of the fontdf CLI byte for byte.
#
# Most changes to the generator are meant to leave output exactly as it was --
# a faster inner loop, a refactor, a lint cleanup. The test suite does not check
# that: it asserts properties of a bitmap, not that every pixel matches what the
# previous commit produced. This does. It builds the baseline revision in a
# throwaway worktree, runs both binaries over the same fonts, and compares the
# generated atlases.
#
#     scripts/ab-compare.sh                          # working tree vs HEAD
#     scripts/ab-compare.sh --baseline main          # ...vs another revision
#     scripts/ab-compare.sh --cjk                    # add the slow CJK pages
#     scripts/ab-compare.sh path/to/font.otf ...     # only these fonts
#
# Exits non-zero if anything differs, naming the configuration that moved.
#
# Requires the test fonts (scripts/download-test-fonts.sh) unless fonts are
# named explicitly.

set -euo pipefail

baseline="HEAD"
with_cjk=0
fonts=()

while [ $# -gt 0 ]; do
    case "$1" in
        --baseline)
            baseline="${2:?--baseline needs a git revision}"
            shift 2
            ;;
        --cjk)
            with_cjk=1
            shift
            ;;
        -h | --help)
            awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0"
            exit 0
            ;;
        -*)
            echo "unknown option: $1" >&2
            exit 2
            ;;
        *)
            fonts+=("$(realpath "$1")")
            shift
            ;;
    esac
done

repo_root=$(git rev-parse --show-toplevel)
cd "$repo_root"

if [ ${#fonts[@]} -eq 0 ]; then
    # Absolute paths: the baseline worktree has no tests/fonts of its own, since
    # the fixtures are git-ignored.
    while IFS= read -r font; do
        fonts+=("$(realpath "$font")")
    done < <(find tests/fonts -maxdepth 1 \( -name '*.ttf' -o -name '*.otf' \) | sort)
fi

if [ ${#fonts[@]} -eq 0 ]; then
    echo "No fonts found. Run: bash scripts/download-test-fonts.sh" >&2
    exit 2
fi

work=$(mktemp -d)
worktree="$work/baseline-tree"
cleanup() {
    git worktree remove --force "$worktree" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT

# Quiet unless something goes wrong, in which case show what cargo said.
build() {
    if ! cargo build --release --features cli --bin fontdf >"$work/build.log" 2>&1; then
        cat "$work/build.log" >&2
        exit 1
    fi
}

echo "Building the working tree..."
build
cp target/release/fontdf "$work/candidate"

echo "Building $baseline ($(git rev-parse --short "$baseline"))..."
git worktree add --detach "$worktree" "$baseline" >/dev/null 2>&1
# Its own target dir, so this build cannot serve the working tree a stale binary.
(cd "$worktree" && build)
cp "$worktree/target/release/fontdf" "$work/baseline"

mkdir -p "$work/a" "$work/b"
identical=0
differing=0

# Blank the page file names before comparing metadata. Two runs write to two
# directories, and older revisions recorded the whole output path in this field
# rather than the bare file name, so it differs for reasons that are not the
# change under test.
normalise_json() {
    sed 's/"image": *"[^"]*"/"image": ""/' "$1"
}

# One run of the candidate writing into a subdirectory. Comparing cannot catch
# this: `save` shipped unable to write to a relative subdirectory, and an A/B
# that used absolute paths called it identical for weeks. Actually running the
# binary the way a person would is what caught it.
smoke_relative_path() {
    local font=$1
    rm -rf "${work:?}/smoke"
    mkdir -p "$work/smoke/sub"

    if ! (cd "$work/smoke" && "$work/candidate" --font "$font" --charset ascii \
        --output sub/atlas >/dev/null 2>"$work/smoke/err"); then
        echo "  CANDIDATE CANNOT WRITE to a relative subdirectory:"
        sed 's/^/    /' "$work/smoke/err"
        return 1
    fi
    if [ ! -f "$work/smoke/sub/atlas.json" ] || [ ! -f "$work/smoke/sub/atlas_0.png" ]; then
        echo "  CANDIDATE wrote nothing to sub/ for a --output of sub/atlas"
        return 1
    fi
}

compare() { # label, then fontdf arguments
    local label=$1
    shift

    rm -rf "${work:?}/a" "${work:?}/b"
    mkdir -p "$work/a" "$work/b"

    # Each run writes into its own directory under a bare output name, which
    # every revision handles the same way. Subdirectory handling is the smoke
    # check above, not part of the comparison.
    if ! (cd "$work/a" && "$work/baseline" --output atlas "$@" >/dev/null 2>"$work/a/err"); then
        echo "  BASELINE FAILED: $label"
        sed 's/^/    /' "$work/a/err"
        differing=$((differing + 1))
        return
    fi
    if ! (cd "$work/b" && "$work/candidate" --output atlas "$@" >/dev/null 2>"$work/b/err"); then
        echo "  CANDIDATE FAILED: $label"
        sed 's/^/    /' "$work/b/err"
        differing=$((differing + 1))
        return
    fi

    local moved=0
    for page in "$work"/a/atlas_*.png; do
        local name
        name=$(basename "$page")
        if ! cmp -s "$page" "$work/b/$name"; then
            echo "  PAGE DIFFERS: $label ($name)"
            moved=1
        fi
    done

    if ! diff -q <(normalise_json "$work/a/atlas.json") \
        <(normalise_json "$work/b/atlas.json") >/dev/null; then
        echo "  METADATA DIFFERS: $label"
        moved=1
    fi

    if [ $moved -eq 0 ]; then
        identical=$((identical + 1))
    else
        differing=$((differing + 1))
    fi
}

smoke_failed=0
if ! smoke_relative_path "${fonts[0]}"; then
    smoke_failed=1
fi

for font in "${fonts[@]}"; do
    name=$(basename "$font")
    echo "$name"

    for format in sdf msdf mtsdf; do
        compare "$name latin1 $format em48" \
            --font "$font" --charset latin1 --format "$format" --em-size 48
    done

    # Other em sizes land the glyphs on different pixel grids.
    compare "$name ascii msdf em96" \
        --font "$font" --charset ascii --format msdf --em-size 96
    compare "$name ascii mtsdf em24" \
        --font "$font" --charset ascii --format mtsdf --em-size 24

    if [ $with_cjk -eq 1 ]; then
        # Many glyphs, many contours per glyph, and enough of them to span pages.
        compare "$name CJK mtsdf em48" \
            --font "$font" --charset unicode-range:4E00-4FFF --format mtsdf --em-size 48 \
            --kerning false
    fi
done

echo
if [ $differing -eq 0 ] && [ $smoke_failed -eq 0 ]; then
    echo "$identical configurations identical, none moved."
    exit 0
fi

if [ $differing -gt 0 ]; then
    echo "$differing of $((identical + differing)) configurations moved."
fi
if [ $smoke_failed -ne 0 ]; then
    echo "The relative-path smoke check failed."
fi
exit 1
