#!/bin/sh
# Stands in for rsvg-convert: writes its arguments into the PDF image.
for arg in "$@"; do
    case "$arg" in
        *.pdf) output=$arg ;;
    esac
done
{ printf '%%PDF-test\n'; printf '%s\n' "$@"; } > "$output"
