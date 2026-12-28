#!/bin/sh
fixture_dir=$(dirname "$0")
echo run >> "$fixture_dir/runs.log"
printf '%%PDF-test\n' > document.pdf
: > document.toc
