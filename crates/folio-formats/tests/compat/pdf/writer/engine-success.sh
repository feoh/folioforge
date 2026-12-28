#!/bin/sh
fixture_dir=$(dirname "$0")
printf '%s\n' "$@" > "$fixture_dir/args.log"
pwd > "$fixture_dir/cwd.log"
echo run >> "$fixture_dir/runs.log"
for arg in "$@"; do
    case "$arg" in
        *.tex|*.html|*.ms|*.typ)
            printf '%s\n' "$arg" > "$fixture_dir/input.log.name"
            cp "$arg" "$fixture_dir/input.log"
            ;;
    esac
done
printf '%%PDF-test\n' > document.pdf
